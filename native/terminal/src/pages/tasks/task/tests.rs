//! How wide the messages of a conversation are, with made-up words.
use super::*;
use crate::{
    pages::tasks::{Spoken, Thread},
    ui::{Earlier, Ticks},
    view::{self, Seen},
};
use egui::{CentralPanel, Context, Frame, Pos2, RawInput, Rect, Ui, vec2};
use togle_session::ChatMeta;

const SHORT: &str = "**Three** agents run `cargo test`.";
const LONG: &str = "The export now uses the **time zone of the report**, and `dates.rs` has a test for \
    each city. Two of the older reports still have the wrong day in their first row, so open them \
    again before you send the file to the customer.";
const LIST: &str =
    "Next steps:\n\n1. Open the **export** page\n2. Choose a city\n3. Compare the days";
const CODE: &str = "```rust\nlet day = report.zone.day(row.time);\n```";
const TABLE: &str = "| City | Day |\n|---|---|\n| Tokyo | Tuesday |\n| Paris | Monday |";

fn room(detail: f32) -> Room {
    Room {
        window: vec2(detail.max(1000.), 900.),
        width: detail,
        narrow: true,
        phone: false,
        geni: false,
        chosen: None,
    }
}

/// These messages in a conversation of this width: their key, whether the
/// person wrote them, and their words. A `picture` is this wide and stands in
/// a message of its own.
fn shown(
    ctx: &Context,
    detail: f32,
    messages: &[(&str, bool, &str)],
    picture: Option<f32>,
) -> Seen<TasksAction> {
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(detail, 3000.));
    let mut seen = None;
    // A message has its height from the frame after the one that drew it in
    // its new width.
    for _ in 0..2 {
        let input = RawInput {
            screen_rect: Some(screen),
            ..RawInput::default()
        };
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                let small = detail <= 545.;
                let mut thread = Thread::new(Earlier::Complete, None, true, small);
                let mut add = |key: &str, me, text, pictures| {
                    let message = Spoken {
                        key: key.to_owned(),
                        me,
                        sender: None,
                        text,
                        meta: ChatMeta::default(),
                        ticks: Ticks::Taken,
                        pictures,
                        remark: None,
                    };
                    thread.add(ui, message);
                };
                for &(key, me, text) in messages {
                    add(key, me, text, None);
                }
                if let Some(wide) = picture {
                    let draw = move |ui: &mut Ui| {
                        let wide = wide.min(ui.available_width());
                        ui.allocate_space(vec2(wide, 116.));
                    };
                    add(
                        "picture",
                        true,
                        "",
                        Some((wide, Box::new(draw) as Slot<'_>)),
                    );
                }
                let said = Conversation {
                    turns: thread.turns(),
                    ..Conversation::default()
                };
                let p = view::colors(ui);
                let page = conversation(p, "one".into(), said, (false, None), room(detail));
                seen = Some(view::show(ui, screen, page));
            });
        });
    }
    seen.expect("the page was drawn")
}

fn ready() -> Context {
    let ctx = Context::default();
    crate::theme::apply_desktop(&ctx);
    ctx
}

/// The conversation without its sides, the most that a bubble takes of it,
/// the room beside the words in a bubble, and the height of a line.
fn sizes(seen: &Seen<TasksAction>, detail: f32) -> (Rect, f32, f32, f32) {
    let page = seen.place(("conversation", "one")).unwrap();
    let inner = page.shrink2(vec2(sides(room(detail)).1, 0.));
    let (part, side, line) = match detail <= 545. {
        true => (0.92, 16., 14. * 1.62),
        false => (0.87, 18., 14.5 * 1.62),
    };
    (inner, inner.width() * part, side, line)
}

fn part(seen: &Seen<TasksAction>, key: &str) -> Rect {
    let place = seen.place((key.to_owned(), 0_usize));
    place.unwrap_or_else(|| panic!("no widgets in {key}"))
}

/// Of the menu button, which stands at the right of the words of an agent.
const MENU: f32 = 45.;

#[test]
fn a_message_with_formats_is_as_wide_as_its_words_and_wraps_at_its_bubble() {
    let ctx = ready();
    let messages = [
        ("short", false, SHORT),
        ("long", false, LONG),
        ("list", false, LIST),
        ("code", false, CODE),
        ("table", false, TABLE),
        ("mine", true, "Use `main` **only**"),
        ("mine long", true, LONG),
    ];
    // The last width of the window comes back after smaller ones.
    for detail in [1168., 795., 600., 420., 360., 795., 1168.] {
        let seen = shown(&ctx, detail, &messages, None);
        let (inner, most, side, line) = sizes(&seen, detail);
        let lines = |key: &str| (part(&seen, key).height() / line).round() as usize;
        for key in ["short", "mine"] {
            let wide = part(&seen, key).width();
            assert_eq!(lines(key), 1, "{key} at {detail}: {:?}", part(&seen, key));
            assert!((100. ..260.).contains(&wide), "{key} at {detail}: {wide}");
        }
        for (key, beside) in [("long", side + MENU), ("mine long", side * 2.)] {
            let wide = part(&seen, key).width();
            assert!(
                (wide - (most - beside)).abs() < 1.,
                "{key} at {detail}: {wide} of {most}"
            );
            // About as many letters on a line as a plain message has.
            let letters = LONG.len() / lines(key);
            assert!(letters >= 27, "{key} at {detail}: {letters} on a line");
        }
        assert_eq!(lines("list"), 5, "at {detail}: {:?}", part(&seen, "list"));
        for (key, least) in [("list", 150.), ("code", 230.), ("table", 130.)] {
            let wide = part(&seen, key).width();
            assert!(wide >= least, "{key} at {detail}: {wide}");
            assert!(
                wide <= most - side - MENU + 0.5,
                "{key} at {detail}: {wide}"
            );
        }
        for key in ["short", "long", "list", "code", "table"] {
            let words = part(&seen, key);
            let menu = seen.place(("options", key)).expect("a menu");
            assert!(menu.left() >= words.right(), "{key}: {menu:?} on {words:?}");
            assert!(menu.right() <= inner.left() + most + 0.5, "{key}: {menu:?}");
            assert!((words.left() - inner.left() - side).abs() < 0.5, "{key}");
        }
        for key in ["mine", "mine long"] {
            let end = part(&seen, key).right() + side;
            assert!((end - inner.right()).abs() < 0.5, "{key}: {end}");
        }
    }
}

/// The words of a message with formats need as much room as plain ones.
#[test]
fn bold_words_change_the_width_of_a_bubble_only_a_little() {
    let ctx = ready();
    let wide = |ctx: &Context, text: &str| {
        let seen = shown(ctx, 795., &[("one", false, text)], None);
        let menu = seen.place(("options", "one")).unwrap();
        let (inner, ..) = sizes(&seen, 795.);
        menu.right() - inner.left()
    };
    let plain = wide(&ctx, "The checks are done.");
    let bold = wide(&ctx, "The checks are **done**.");
    assert!((0. ..8.).contains(&(bold - plain)), "{bold} and {plain}");
    // The kept width belongs to the words, so a reply that grows gets more.
    let more = wide(&ctx, "The checks are **done**. Look at the last page.");
    assert!(more > bold + 100., "{more} after {bold}");
    // It also belongs to the size of a point.
    ctx.set_pixels_per_point(1.5);
    let large = wide(&ctx, "The checks are **done**. Look at the last page.");
    assert!((large - more).abs() < 4., "{large} and {more}");
}

#[test]
fn a_picture_alone_keeps_its_size_and_shrinks_in_a_narrow_window() {
    let ctx = ready();
    for (detail, wide) in [(795., 392.), (360., 392.), (795., 192.)] {
        let seen = shown(&ctx, detail, &[], Some(wide));
        let (inner, most, side, _) = sizes(&seen, detail);
        let place = part(&seen, "picture");
        let expected = wide.min(most - side * 2.);
        assert!(
            (place.width() - expected).abs() < 1.,
            "{place:?} at {detail}"
        );
        assert!((place.right() + side - inner.right()).abs() < 0.5);
    }
}
