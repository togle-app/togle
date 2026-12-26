use super::*;
use crate::ui::Ticks;
use egui::{Context, Event, PointerButton, Pos2, RawInput};

const QUESTIONS: [&str; 6] = [
    "First question",
    "Review [changes](https://unseen.invalid) please",
    "Replying to “Previous words”\n\nThird question",
    "Fourth question",
    "Fifth question",
    "Last question",
];

struct Frame {
    buttons: Vec<(String, Rect)>,
    offset: f32,
    earlier: bool,
    selected: Option<Id>,
    pinned: Option<Id>,
    /// Where each question starts, from the top of the conversation.
    tops: Vec<f32>,
}

impl Frame {
    fn shows(&self, label: &str) -> bool {
        self.buttons.iter().any(|(text, _)| text == label)
    }

    fn button(&self, label: &str) -> Rect {
        self.buttons
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("missing {label} in {:?}", self.buttons))
            .1
    }
}

fn render(ctx: &Context, events: Vec<Event>, count: usize, scope: Id) -> Frame {
    render_height(ctx, events, count, scope, 242.)
}

fn render_height(ctx: &Context, events: Vec<Event>, count: usize, scope: Id, height: f32) -> Frame {
    render_turns(ctx, events, 0..count, scope, height)
}

/// Draws only some of the questions, like a report that brings the last ones.
fn render_turns(
    ctx: &Context,
    events: Vec<Event>,
    shown: std::ops::Range<usize>,
    scope: Id,
    height: f32,
) -> Frame {
    ctx.enable_accesskit();
    let mut result = Frame {
        buttons: Vec::new(),
        offset: 0.,
        earlier: false,
        selected: None,
        pinned: None,
        tops: Vec::new(),
    };
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(430., height))),
        events,
        ..Default::default()
    };
    let output = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut rail = ThreadRail::new(ui, scope, shown.len());
            let log = rail
                .scroll(
                    ScrollArea::vertical()
                        .id_salt(scope)
                        .auto_shrink([false, false])
                        .stick_to_bottom(true),
                )
                .show(ui, |ui| {
                    rail.begin(ui);
                    for index in shown.clone() {
                        let text = QUESTIONS[index];
                        let card = YouCard {
                            sender: None,
                            text,
                            at: Some(1_780_123_456_000),
                            ticks: Ticks::Taken,
                            pictures: false,
                            page: None,
                        };
                        rail.question(ui, index, card, |_| {});
                        ui.add_space(150.);
                    }
                });
            result.offset = log.state.offset.y;
            let start = log.inner_rect.top() - result.offset;
            let tops = rail.turns.iter().map(|turn| turn.rect.top() - start);
            result.tops = tops.collect();
            result.earlier = rail.show(ui, &log, true);
            let kept = ui.data(|data| data.get_temp::<Position>(scope.with("questions")));
            result.selected = kept.and_then(|position| position.picked);
            result.pinned = kept.and_then(|position| position.pinned);
        });
    });
    result.buttons = output
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .iter()
        .filter_map(|(_, node)| {
            if node.role() != egui::accesskit::Role::Button {
                return None;
            }
            let bounds = node.bounds()?;
            let rect = Rect::from_min_max(
                pos2(bounds.x0 as f32, bounds.y0 as f32),
                pos2(bounds.x1 as f32, bounds.y1 as f32),
            );
            Some((node.label()?.to_owned(), rect))
        })
        .collect();
    result
}

fn key(key: Key) -> Vec<Event> {
    [true, false]
        .into_iter()
        .map(|pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
        .collect()
}

#[test]
fn only_long_threads_show_turns_and_jump_keeps_its_place_as_answers_arrive() {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let scope = Id::new("local-7");
    let frame = |events, count| render(&ctx, events, count, scope);
    assert!(frame(vec![], 2).buttons.is_empty());
    frame(vec![], 5);
    let last = frame(vec![], 5);
    assert!(last.offset > 480.);
    assert_eq!(last.buttons.len(), 6);
    assert!(last.button("Third question").width() > 20.);
    assert!(
        last.buttons
            .iter()
            .all(|(title, _)| !title.contains("unseen") && !title.contains("Previous words"))
    );
    let pos = last.button("Review changes please").center();
    let click = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(vec![Event::PointerMoved(pos), click(true)], 5);
    let moved = frame(vec![click(false)], 5);
    assert!(!moved.earlier);
    assert_eq!(moved.selected, Some(scope.with("questions").with(1_usize)));
    frame(vec![], 5);
    let read = frame(vec![], 5);
    let start = read.tops[1];
    assert!(
        (start - read.offset).abs() < 9.,
        "{} starts at {start}",
        read.offset
    );
    let appended = frame(vec![], 6);
    assert!((read.offset - appended.offset).abs() <= 1.);
    let other = render(&ctx, vec![], 6, Id::new("server-7"));
    assert!(other.selected.is_none());
    assert!(other.offset > read.offset + 300.);
}

#[test]
fn keyboard_focus_moves_between_questions_without_jumping_until_activation() {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let scope = Id::new("session");
    let frame = |events| render(&ctx, events, 6, scope);
    frame(vec![]);
    let end = frame(vec![]).offset;
    let id = scope.with("questions");
    ctx.memory_mut(|memory| memory.request_focus(id.with(5_usize)));
    frame(vec![]);
    frame(key(Key::ArrowUp));
    assert!(ctx.memory(|m| m.has_focus(id.with(4_usize))));
    frame(key(Key::End));
    assert!(ctx.memory(|m| m.has_focus(id.with(5_usize))));
    frame(key(Key::Home));
    frame(key(Key::ArrowDown));
    assert!(ctx.memory(|m| m.has_focus(id.with(0_usize))));
    assert_eq!(frame(vec![]).offset, end);
    frame(key(Key::Enter));
    frame(vec![]);
    assert!(frame(vec![]).offset < 1.);
    frame(key(Key::Home));
    assert!(frame(key(Key::Enter)).earlier);
    assert!(!frame(vec![]).earlier);
}

#[test]
fn wheel_over_an_overflowing_rail_browses_earlier_marks_without_scrolling_chat() {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let scope = Id::new("short-window");
    let frame = |events| render_height(&ctx, events, 6, scope, 73.);
    frame(vec![]);
    let end = frame(vec![]);
    let position = end.button("Last question").center();
    assert!(!end.buttons.iter().any(|(text, _)| text == "First question"));
    let scroll = |at| {
        vec![
            Event::PointerMoved(at),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., 65.),
                modifiers: Modifiers::NONE,
            },
        ]
    };
    let mut next = frame(scroll(position));
    for _ in 0..14 {
        next = frame(vec![]);
    }
    assert_eq!(next.offset, end.offset);
    assert!(next.button("Show earlier turns").is_positive());
    frame(scroll(position - vec2(66., 0.)));
    let moved = frame(vec![]);
    assert!(moved.offset < end.offset);
}

#[test]
fn the_question_of_the_answer_on_the_screen_stays_above_it() {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let scope = Id::new("pinned");
    let frame = |events| render(&ctx, events, 6, scope);
    frame(vec![]);
    let end = frame(vec![]);
    let turn = |index: usize| Some(scope.with("questions").with(index));
    // The last answer is shorter than the view, so its question still shows.
    assert_eq!(end.pinned, turn(4));
    let over = Event::PointerMoved(pos2(120., 120.));
    let wheel = |delta| Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0., delta),
        modifiers: Modifiers::NONE,
    };
    frame(vec![over, wheel(1e4)]);
    let mut top = frame(vec![]);
    for _ in 0..20 {
        top = frame(vec![]);
    }
    assert_eq!((top.offset, top.pinned), (0., None));
}

#[test]
fn a_pinned_task_prompt_masks_the_full_answer_row_including_beside_the_bubble() {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let mut viewport = Rect::NOTHING;
    let mut paper = Color32::TRANSPARENT;
    let output = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let mut rail = ThreadRail::new(ui, Id::new("pinned-task"), 1);
            let text = r#"<send_user_message_question_reply>[{"questionItemId":"a","question":"Which devices?","answer":"Use both"}]</send_user_message_question_reply>"#;
            let card = YouCard {
                sender: None,
                text, at:None, ticks:Ticks::Taken, pictures:false, page:Some(crate::ui::TaskPage::Wide),
            };
            ui.set_width(620.);
            rail.question(ui, "turn", card, |_| {});
            let top = rail.turns[0].rect.bottom() + 10.;
            viewport = Rect::from_x_y_ranges(rail.column, top..=top + 300.);
            paper = palette(ui.visuals()).surface;
            assert!(rail.turns[0].rect.left() > viewport.left() + 80.);
            assert!(rail.pin(ui, viewport).is_some());
        });
    });
    let covered = output.shapes.iter().any(|shape| {
        let egui::Shape::Mesh(mesh) = &shape.shape else {
            return false;
        };
        let left = mesh.vertices.iter().any(|v| {
            v.color == paper && v.pos.x <= viewport.left() && v.pos.y >= viewport.top() + 40.
        });
        let right = mesh.vertices.iter().any(|v| {
            v.color == paper && v.pos.x >= viewport.right() && v.pos.y >= viewport.top() + 40.
        });
        left && right
    });
    assert!(covered);
    for part in ["Which devices?", "Use both"] {
        assert!(
            output.shapes.iter().any(|shape| {
                let egui::Shape::Text(label) = &shape.shape else {
                    return false;
                };
                label.galley.text() == part && label.visual_bounding_rect().top() >= viewport.top()
            }),
            "missing pinned {part}"
        );
    }
}

#[test]
fn a_reader_far_from_the_end_can_go_back_to_it() {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let scope = Id::new("away");
    let frame = |events| render(&ctx, events, 6, scope);
    const LATEST: &str = "Go to the latest";
    frame(vec![]);
    let end = frame(vec![]);
    assert!(!end.shows(LATEST));
    let press = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let click = |pos| {
        frame(vec![Event::PointerMoved(pos), press(pos, true)]);
        frame(vec![press(pos, false)]);
        frame(vec![]);
        frame(vec![])
    };
    let away = click(end.button("First question").center());
    assert!(away.offset < end.offset - AWAY);
    let back = click(away.button(LATEST).center());
    assert!((back.offset - end.offset).abs() < 1.);
    assert!(!back.shows(LATEST) && back.selected.is_none());
}

#[test]
fn words_in_view_stay_in_place_when_turns_come_and_go_above_them() {
    let ctx = Context::default();
    crate::theme::apply(&ctx);
    let frame = |events, shown, scope, height| render_turns(&ctx, events, shown, scope, height);
    let long = Id::new("long");
    frame(vec![], 2..6, long, 242.);
    frame(vec![], 2..6, long, 242.);
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0., 150.),
        modifiers: Modifiers::NONE,
    };
    frame(
        vec![Event::PointerMoved(pos2(120., 120.)), wheel],
        2..6,
        long,
        242.,
    );
    let mut read = frame(vec![], 2..6, long, 242.);
    for _ in 0..20 {
        read = frame(vec![], 2..6, long, 242.);
    }
    // Where the fourth question stands in the view.
    let place = |frame: &Frame, index: usize| frame.tops[index] - frame.offset;
    let before = place(&read, 1);
    let earlier = frame(vec![], 0..6, long, 242.);
    assert!(earlier.offset > read.offset + 200.);
    assert!((place(&earlier, 3) - before).abs() < 1.);
    let settled = frame(vec![], 0..6, long, 242.);
    assert_eq!(settled.offset, earlier.offset);
    let moved_on = frame(vec![], 1..6, long, 242.);
    assert!((place(&moved_on, 2) - before).abs() < 1.);

    // At the end the newest words show, also when old turns leave the list.
    let end = Id::new("end");
    frame(vec![], 0..5, end, 242.);
    let last = frame(vec![], 0..5, end, 242.);
    let next = frame(vec![], 1..6, end, 242.);
    let settled = frame(vec![], 1..6, end, 242.);
    assert!((next.offset - settled.offset).abs() < 1.);
    assert!((place(&settled, 4) - place(&last, 4)).abs() < 9.);

    // A short conversation shows the earlier turns from their start.
    let short = Id::new("short");
    frame(vec![], 5..6, short, 420.);
    assert_eq!(frame(vec![], 5..6, short, 420.).offset, 0.);
    assert_eq!(frame(vec![], 0..6, short, 420.).offset, 0.);
    assert_eq!(frame(vec![], 0..6, short, 420.).offset, 0.);
}
