use super::*;
use egui::{CentralPanel, Event, Modifiers, PointerButton, Pos2, RawInput, pos2};

fn key(image: u64) -> Key {
    Key {
        message: "turn-1".into(),
        image,
        large: false,
    }
}

fn sample() -> ColorImage {
    ColorImage::from_rgba_unmultiplied([1, 1], &[124, 0, 0, 255])
}

fn context() -> Context {
    let ctx = Context::default();
    togle_native_terminal::theme::apply(&ctx);
    ctx
}

fn frame(
    ctx: &Context,
    pictures: &mut Pictures,
    copied: bool,
    visible: bool,
    events: Vec<Event>,
) -> f32 {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420., 300.))),
        events,
        ..RawInput::default()
    };
    let mut bottom = 0.;
    let _ = ctx.run(input, |ctx| {
        pictures.begin(ctx, Path::new("fixture"), 1, 1);
        CentralPanel::default().show(ctx, |ui| {
            if !visible {
                ui.set_clip_rect(Rect::NOTHING);
            }
            let images = [ImageAttachment {
                id: 9,
                name: "Garden.png".into(),
                copied,
            }];
            pictures.show(ui, "turn-1", &images, &mut Pressed::default());
            bottom = ui.cursor().top();
        });
    });
    bottom
}

#[test]
fn only_visible_images_load_and_every_state_reserves_the_same_height() {
    let ctx = context();
    for copied in [false, true] {
        let mut pictures = Pictures::default();
        let height = frame(&ctx, &mut pictures, copied, false, vec![]);
        assert!(pictures.wanted.is_none());
        assert_eq!(frame(&ctx, &mut pictures, copied, true, vec![]), height);
        assert_eq!(pictures.wanted, Some(key(9)));
        for pixels in [None, Some(sample())] {
            pictures.cache.clear();
            pictures.remember(&ctx, key(9), pixels);
            assert_eq!(frame(&ctx, &mut pictures, copied, true, vec![]), height);
            assert!(pictures.wanted.is_none());
        }
    }
}

#[test]
fn a_click_opens_the_same_message_and_closing_discards_late_large_results() {
    let ctx = context();
    let mut pictures = Pictures::default();
    pictures.begin(&ctx, Path::new("fixture"), 1, 1);
    pictures.remember(&ctx, key(9), Some(sample()));
    frame(&ctx, &mut pictures, false, true, vec![]);
    let pos = pos2(72., 56.);
    for pressed in [true, false] {
        let click = Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(
            &ctx,
            &mut pictures,
            false,
            true,
            vec![Event::PointerMoved(pos), click],
        );
    }
    let expected = Key {
        large: true,
        ..key(9)
    };
    assert_eq!(pictures.open, Some((expected.clone(), "Garden.png".into())));
    assert_eq!(pictures.lookup(&expected), PictureView::Loading);
    assert_eq!(pictures.wanted, Some(expected.clone()));
    pictures.open = None;
    pictures.remember(&ctx, expected, Some(sample()));
    assert_eq!(pictures.cache.len(), 1);
    assert!(!pictures.cache[0].0.large);
}

#[test]
fn cache_includes_message_and_drops_late_results_after_session_or_host_change() {
    let ctx = context();
    let mut pictures = Pictures::default();
    let mut before = (Path::new("fixture"), 1, 1);
    for after in [
        (Path::new("fixture"), 1, 2),
        (Path::new("fixture"), 2, 2),
        (Path::new("other"), 2, 2),
    ] {
        pictures.begin(&ctx, before.0, before.1, before.2);
        pictures.remember(&ctx, key(9), Some(sample()));
        let other = Key {
            message: "other".into(),
            ..key(9)
        };
        assert_eq!(pictures.lookup(&other), PictureView::Loading);
        let (sender, receiver) = mpsc::channel();
        pictures.pending = Some((other, receiver));
        sender.send(Some(sample())).unwrap();
        pictures.begin(&ctx, after.0, after.1, after.2);
        assert!(pictures.cache.is_empty());
        assert!(pictures.pending.is_none());
        before = after;
    }
}

#[test]
fn failed_requests_are_cached_and_only_one_read_can_be_outstanding() {
    let ctx = context();
    let endpoint = Path::new("fixture");
    let mut pictures = Pictures::default();
    pictures.begin(&ctx, endpoint, 1, 1);
    for image in 0..2 * SMALL as u64 {
        pictures.remember(&ctx, key(image), None);
    }
    assert_eq!(pictures.cache.len(), SMALL);
    assert_eq!(
        pictures.lookup(&key(SMALL as u64)),
        PictureView::Unavailable
    );
    assert!(pictures.wanted.is_none());
    pictures.lookup(&key(1));
    pictures.lookup(&key(2));
    assert_eq!(pictures.wanted.take(), Some(key(1)));
    let (sender, receiver) = mpsc::channel();
    pictures.pending = Some((key(1), receiver));
    pictures.lookup(&key(2));
    assert!(pictures.wanted.is_none());
    drop(sender);
    pictures.begin(&ctx, endpoint, 1, 1);
    assert_eq!(pictures.lookup(&key(1)), PictureView::Unavailable);
}
